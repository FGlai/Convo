"""Check a trusted local build before running any Convo command."""
from __future__ import annotations

import ctypes
import hashlib
from functools import lru_cache
import mmap
import os
from pathlib import Path
import tomllib

ROOT = Path(__file__).resolve().parents[1]
RELEASE = ROOT / "target/release/convo.exe"


def sha(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


@lru_cache(maxsize=8)
def _cached_sha(path, size, modified):
    return sha(path)


def check_binary(exe, *, standalone_copy=False):
    """Verify the selected file even when a window test runs without verify.py."""
    path = Path(exe).resolve(strict=True)
    selected = os.environ.get("CONVO_TEST_EXE")
    if selected and not standalone_copy and path != Path(selected).resolve(strict=True):
        raise ValueError(f"Wrong test path: {path}, expected {selected}")
    expected = os.environ.get("CONVO_TEST_SHA256")
    if not expected:
        check_build(RELEASE)
        stat = RELEASE.stat()
        expected = _cached_sha(RELEASE, stat.st_size, stat.st_mtime_ns)
    stat = path.stat()
    if _cached_sha(path, stat.st_size, stat.st_mtime_ns) != expected:
        raise ValueError(f"Unexpected build at {path}")
    return path


def build_inputs(root=ROOT):
    """Same path set and ordering as the Rust build script."""
    files = [root / name for name in ("build.rs", "Cargo.toml", "Cargo.lock", "LICENSE",
                                      "plugins/starter.convo.json", "plugins/personal.convo.json")]
    for folder, pattern in (("src", "*.rs"), ("assets", "*")):
        files.extend(f for f in (root / folder).rglob(pattern) if f.is_file() and not f.is_symlink())
    return sorted(files, key=lambda f: f.relative_to(root).as_posix())


def source_fingerprint(root=ROOT):
    digest = hashlib.sha256()
    for file in build_inputs(root):
        digest.update(file.relative_to(root).as_posix().encode("utf-8") + b"\0")
        digest.update(bytes.fromhex(sha(file)))
    return "sha256:" + digest.hexdigest()


def check_fingerprint(exe, root=ROOT):
    expected = source_fingerprint(root)
    with exe.open("rb") as file, mmap.mmap(file.fileno(), 0, access=mmap.ACCESS_READ) as data:
        if data.find(expected.encode("ascii")) < 0:
            raise ValueError(f"Source fingerprint mismatch at {exe}. Rebuild from the current source.")
    return expected


def check_build(path):
    """Check resources without starting a possibly stale program."""
    exe = path.resolve(strict=True)
    version = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["package"]["version"]
    inputs = build_inputs()
    latest = max(inputs, key=lambda f: f.stat().st_mtime_ns)
    if latest.stat().st_mtime_ns > exe.stat().st_mtime_ns:
        raise ValueError(f"Refusing stale build {exe}. Rebuild after changes to {latest}")
    check_fingerprint(exe)
    if os.name == "nt":
        api = ctypes.WinDLL("version", use_last_error=True)
        size = api.GetFileVersionInfoSizeW(str(exe), None)
        data = ctypes.create_string_buffer(size)
        result = ctypes.c_wchar_p()
        length = ctypes.c_uint()
        if not (size and api.GetFileVersionInfoW(str(exe), 0, size, data)
                and api.VerQueryValueW(data, r"\StringFileInfo\040904b0\FileVersion",
                                       ctypes.byref(result), ctypes.byref(length))):
            raise ValueError(f"Missing Windows file version in {exe}")
        if result.value != version:
            raise ValueError(f"Wrong Windows file version at {exe}: {result.value}, expected {version}")
    return "Convo " + version


if __name__ == "__main__":
    print(source_fingerprint())
