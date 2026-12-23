"""Run black-box checks against a release executable or an extracted portable ZIP."""
from __future__ import annotations

import argparse
import contextlib
import datetime
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import zipfile
from collections import Counter

from build_identity import RELEASE, check_build, sha, source_fingerprint
from check_public import PUBLIC, SPDX, check_public
from source_archives import BUNDLE, DEPENDENCIES, SOURCE, SUMS, verify_release_set, verify_source

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
PYTHON = Path(sys.executable).resolve()


def integrity(directory, *, exact=True):
    files = {}
    for entry in (directory / "SHA256SUMS.txt").read_text("utf-8").splitlines():
        checksum, name = entry.split("  ", 1)
        target = (directory / name).resolve(strict=True)
        if not target.is_relative_to(directory) or name in files or sha(target) != checksum:
            raise ValueError(f"Unexpected archive file or checksum for {name}")
        files[name] = checksum
    if exact:
        expected = {p.relative_to(directory).as_posix() for p in directory.rglob("*") if p.is_file()}
        assert expected == set(files) | {"SHA256SUMS.txt"}
    required = set(PUBLIC) | {"Convo.exe", SOURCE, "THIRD-PARTY-NOTICES.txt", "notices/option-ext-0.2.0.crate"}
    if set(files) != required:
        raise ValueError(f"Unexpected manifest entries: {required.symmetric_difference(files)}")
    for name in PUBLIC:
        if files.get(name) != sha(ROOT / name):
            raise ValueError(f"Release file does not match current source: {directory / name}")
    verify_source(directory / SOURCE)
    print("PASS checksums", len(files))
    return len(files)


@contextlib.contextmanager
def select(opts):
    if opts.bundle:
        with tempfile.TemporaryDirectory(prefix="中文 交付验收 ", dir=TARGET) as tmp:
            folder = (Path(tmp) / "Convo").resolve()
            with zipfile.ZipFile(opts.bundle) as bundle:
                names = bundle.namelist()
                assert len(set(names)) == len(names) and bundle.testzip() is None
                for name in names:
                    if not (Path(tmp) / name).resolve().is_relative_to(folder):
                        raise ValueError(f"Invalid archive path: {name}")
                bundle.extractall(tmp)
            count = integrity(folder)
            yield folder / "Convo.exe", folder, count
    else:
        exe = opts.exe.resolve(strict=True)
        folder = exe.parent if (exe.parent / "index.html").exists() else ROOT
        count = None
        if (exe.parent / "SHA256SUMS.txt").is_file():
            folder = exe.parent
            count = integrity(folder, exact=False)
        yield exe, folder, count


def main():
    parser = argparse.ArgumentParser()
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--bundle", type=Path, help="local portable release ZIP produced by release.py")
    source.add_argument("--exe", type=Path, default=RELEASE)
    parser.add_argument("--match-build", type=Path, metavar="EXE", default=RELEASE,
                        help="require an exact match before launching (default: target/release/convo.exe)")
    parser.add_argument("--suite", choices=["all", "protocol", "window", "desktop", "web", "performance"], default="all")
    parser.add_argument("--runs", type=int, default=7)
    parser.add_argument("--out", type=Path, default=TARGET/"verification.json")
    opts = parser.parse_args()
    if not __debug__ or os.environ.get("PYTHONOPTIMIZE"):
        parser.error("These tests require Python assertions to be enabled")
    TARGET.mkdir(exist_ok=True)
    opts.out.parent.mkdir(parents=True, exist_ok=True)
    result = {"started": datetime.datetime.now(datetime.timezone.utc).isoformat(), "passed": False, "steps": []}
    env = dict(os.environ, PYTHONUTF8="1", PYTHONDONTWRITEBYTECODE="1", PYTHONUNBUFFERED="1")
    if opts.bundle:
        result["zipSha256"] = sha(opts.bundle)
    def task(name, *argv, timeout=155):
        print("\n==", name, "==", flush=True)
        started = time.monotonic()
        step = {"name": name}
        result["steps"].append(step)
        with tempfile.TemporaryDirectory(prefix="Convo verification ", dir=TARGET) as data:
            images = Path(data) / "process-images.jsonl"
            try:
                code = subprocess.run(list(argv), env=dict(env, CONVO_DATA_DIR=data, CONVO_TEST_IMAGES=str(images)),
                                      cwd=ROOT, timeout=timeout).returncode
                step["exitCode"] = code
            finally:
                step["seconds"] = round(time.monotonic()-started, 2)
                if images.is_file():
                    starts = [json.loads(line) for line in images.read_text("utf-8").splitlines()]
                    step["checkedProcesses"] = len(starts)
                    step["processImages"] = sorted({s["path"] for s in starts})
                    step["launchEntries"] = dict(Counter(s["entry"] for s in starts))
        if code:
            raise SystemExit(f"Failed: {name} (exit {code})")

    try:
        check_public()
        reference = opts.match_build.resolve(strict=True)
        result["reference"] = str(reference)
        result["referenceSha256"] = sha(reference)
        version = check_build(reference)
        result["sourceFingerprint"] = source_fingerprint()
        print("Reference", version, reference, "SHA256", result["referenceSha256"], flush=True)
        with select(opts) as (exe, folder, count):
            exe = exe.resolve(strict=True)
            result["executable"] = str(exe)
            result["directory"] = str(exe.parent)
            result["resources"] = str(folder)
            result["exeSha256"] = sha(exe)
            if result["exeSha256"] != result["referenceSha256"]:
                raise SystemExit(f"Build mismatch. Refusing to launch {exe}, expected {reference}")
            env["CONVO_TEST_EXE"] = str(exe)
            env["CONVO_TEST_SHA256"] = result["exeSha256"]
            result["version"] = subprocess.check_output([exe, "--version"], timeout=8, text=True).strip()
            if result["version"] != version:
                raise SystemExit(f"Expected {version} at {exe}, got {result['version']}")
            info = json.loads(subprocess.check_output([exe, "--build-info"], timeout=8))
            if info["sourceFingerprint"] != result["sourceFingerprint"] or "Convo "+info["version"] != version:
                raise SystemExit(f"Embedded source fingerprint or version disagrees at {exe}")
            if info["product"] != "Convo" or info["license"] != SPDX:
                raise SystemExit("Unexpected program identity")
            if subprocess.check_output([exe, "--license"], timeout=8) != (folder / "LICENSE").read_bytes():
                raise SystemExit("Unexpected embedded license text")
            if opts.bundle and opts.bundle.name == BUNDLE:
                directory = opts.bundle.resolve().parent
                if (directory / SUMS).exists() or (directory / DEPENDENCIES).exists():
                    verify_release_set(directory, info)
                    result["releaseSetVerified"] = True
            result["target"] = info["target"]
            print("Testing", result["version"], exe, "SHA256", result["exeSha256"], flush=True)
            if count is not None:
                result["verifiedFiles"] = count
            examples = folder / "examples"
            env["CONVO_TEST_EXAMPLES"] = str(examples)
            def test(name, *args, timeout=155):
                task(name + (" --desktop" if "--desktop" in args else ""),
                     PYTHON, ROOT/"tests"/(name+".py"), "--exe", exe, *args, timeout=timeout)
            if opts.suite in {"all", "protocol"}:
                for plugin in (p for p in PUBLIC if p.endswith(".convo.json")):
                    task(f"{plugin} validation", exe, "--validate-plugin", folder / plugin)
                task("CLI validation", exe, "--file", examples/"tool-form.ndjson", "--validate")
                task("Python example", PYTHON, examples/"agent.py", "--exe", exe, "--check")
                test("mcp_sdk")
            if opts.suite in {"all", "desktop", "window"}:
                test("mcp_sdk", "--desktop")
                test("windows_cli")
                test("windows_organizer")
                test("windows_folding")
            if opts.suite in {"all", "desktop"}:
                for name in ("windows_canvas", "windows_history", "windows_surface", "windows_desktop", "windows_stream", "windows_connections",
                             "windows_tools", "windows_agent", "windows_personal"):
                    test(name)
                task("launchers", PYTHON, ROOT/"tests/windows_launchers.py", "--directory", folder)
            if opts.suite in {"all", "web"}:
                task("offline HTML source", PYTHON, ROOT/"scripts/pack_web.py", "--check")
                assert sha(folder/"index.html") == sha(ROOT/"index.html")
                task("offline Chromium", "node", ROOT/"tests/web.cjs", folder/"index.html")
                task("offline manual source", PYTHON, ROOT/"scripts/pack_manual.py", "--check")
                task("offline manual Chromium", "node", ROOT/"tests/manual.cjs", folder/"使用手册.html")
            if opts.suite in {"all", "performance"}:
                test("performance", "--runs", str(opts.runs), timeout=70+opts.runs*10)
                result["performance"] = json.loads((TARGET/"performance.json").read_text("utf-8"))
            assert sha(exe) == result["exeSha256"], "Executable changed during validation"
            assert sha(reference) == result["referenceSha256"], "Reference build changed during validation"
            check_build(reference)
            if count is not None:
                assert integrity(folder, exact=bool(opts.bundle)) == count
        result["passed"] = True
        print("PASS", len(result["steps"]), "steps")
    finally:
        result["finished"] = datetime.datetime.now(datetime.timezone.utc).isoformat()
        opts.out.write_text(json.dumps(result, ensure_ascii=False, indent=2)+"\n", "utf-8")
        print("Report", opts.out)


if __name__ == "__main__":
    main()
