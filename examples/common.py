"""Helpers shared by the self-contained examples. Python 3.10 or newer."""
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent


def executable(override=None):
    if override:
        return Path(override).resolve(strict=True)
    for name in ("Convo.exe", "target/release/convo.exe", "dist/Convo.exe", "target/release/convo"):
        if (ROOT / name).is_file():
            return ROOT / name
    raise SystemExit("Convo not found. Use --exe PATH or build a release first.")


def write_config(directory, name, config):
    path = Path(directory, name + ".json")
    path.write_text(json.dumps(config, ensure_ascii=False, indent=2), encoding="utf-8")
    return path


def tools_config(directory):
    return write_config(directory, "tools", {
        "command": str(Path(sys.executable).resolve()),
        "args": ["-I", str(HERE / "mock_tools.py")],
        "allowedTools": ["project_status"],
        "timeoutSeconds": 10,
    })
