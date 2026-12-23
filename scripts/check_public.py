"""Check the reviewed Convo source and portable file lists without requiring Git."""
from pathlib import Path, PurePosixPath, PureWindowsPath
import json
import os
import posixpath
import re
import tomllib
from urllib.parse import unquote, urlsplit

from build_identity import ROOT, build_inputs, sha

# Do not distribute unrelated files a developer may keep under examples/
# (for example, a personal connection profile or diagnostic screenshot).
PUBLIC = (
    "index.html", "使用手册.html", "README.md", "README.en.md", "开始使用.txt",
    "LICENSE", "PRIVACY.md", "CHANGELOG.md", "CONTRIBUTING.md", "SECURITY.md",
    "docs/ARCHITECTURE.md", "docs/MANUAL.md", "docs/HELP.md", "docs/LICENSING.md", "docs/RELEASE.md",
    "docs/RELEASE_NOTES.md",
    "start.cmd", "start-workspace.cmd", "start-compact.cmd", "start-bar.cmd", "start-agent.cmd", "start-model.cmd",
    "docs/canvas.png", "docs/workbench.png", "docs/desktop.png", "docs/bar.png", "docs/PROTOCOL.md", "docs/TESTING.md",
    "docs/help.png", "docs/ledger.png", "docs/review.png", "docs/tabs.png",
    "plugins/starter.convo.json", "plugins/personal.convo.json", "docs/PLUGINS.md",
    "examples/grades/start.cmd", "examples/grades/grades.convo.json",
    "examples/review/start.cmd", "examples/review/review.convo.json",
    "examples/agent.py", "examples/common.py", "examples/feedback.ndjson", "examples/mcp.json",
    "examples/mock_model.py", "examples/mock_tools.py", "examples/model.local.json",
    "examples/model.remote.json", "examples/run_tools.py", "examples/tool-form.ndjson",
    "notices/README.md", "notices/lucide.txt", "notices/taffy-0.16.1.txt",
)

SOURCE_LIST = "scripts/source-files.txt"
LICENSE_SHA256 = "0d96a4ff68ad6d4b6f1f30f713b18d5184912ba8dd389f86aa7710db079abcb0"
SPDX = "AGPL-3.0-only"
SLOGAN = "Convo — Chat once. Reuse always"
PRIVATE = {".local", ".git", ".env", ".venv", ".cargo", "node_modules", "target", "dist", "__pycache__"}
FORBIDDEN = re.compile(
    r"(?i)(?:^\.env(?:\.|$)|\.(?:db|sqlite3?)(?:-\w+)?$|\.(?:exe|dll|pdb|zip|log|pem|p12|pfx|key|pyc|bak)$)"
)
SENSITIVE = re.compile(
    r"(?i)-----BEGIN (?:\w+ )*PRIVATE KEY-----"
    r"|\b(?:sk-|gh[opsu]_|github_pat_)[a-z0-9_-]{18,}"
    r"|https?://[^\s/@:]+:[^\s/@]+@"
    r"|[a-z]:[\\/]+Users[\\/]+(?!Public\b)[^\\/\s<]+[\\/]"
)
LINK = re.compile(r"\[[^\]\n]*\]\(([^)\n]+)\)")


def safe_file(root, name):
    """Reject absolute paths, Windows aliases, hidden profiles and linked files."""
    path = PurePosixPath(name)
    if (not name or "\\" in name or ":" in name or name != path.as_posix() or
            path.is_absolute() or any(part in {"..", "."} or part.lower() in PRIVATE or
            part.endswith((".", " ")) or PureWindowsPath(part).is_reserved() or
            FORBIDDEN.search(part) for part in path.parts)):
        raise ValueError(f"Unsafe source path: {name!r}")
    item = root / path
    if item.resolve(strict=True) != item or not item.is_file():
        raise ValueError(f"Expected a regular, unlinked source file: {name}")
    return item


def source_names(root=ROOT):
    names = safe_file(root, SOURCE_LIST).read_text("utf-8").splitlines()
    if names != sorted(names) or len({s.casefold() for s in names}) != len(names):
        raise ValueError(f"{SOURCE_LIST} must be sorted and unique, including on Windows")
    required = set(PUBLIC) | {SOURCE_LIST, ".gitattributes", ".gitignore"}
    required.update(p.relative_to(root).as_posix() for p in build_inputs(root))
    for folder in ("scripts", "tests", "web"):
        required.update(p.relative_to(root).as_posix() for p in (root / folder).rglob("*")
                        if p.is_file() and p.suffix in {".py", ".cjs", ".ps1", ".js", ".css", ".html", ".rs"})
    if missing := sorted(required.difference(names)):
        raise ValueError(f"Review and add missing files in {SOURCE_LIST}: {missing}")
    for name in names:
        safe_file(root, name)
    return names


def check_links(name, content, allowed):
    for ref in LINK.findall(content):
        url = urlsplit(ref)
        if url.scheme == "https" and url.hostname:
            continue
        target = posixpath.normpath(posixpath.join(posixpath.dirname(name), unquote(url.path)))
        if url.scheme or url.netloc or (url.path and target not in allowed):
            raise ValueError(f"Broken or unsafe link in {name}: {ref}")


def check_text(name, content):
    if match := SENSITIVE.search(content):
        line = content.count("\n", 0, match.start()) + 1
        raise ValueError(f"Inspect possible credential or local user path in {name} at line {line}")
    if name.endswith(".json"):
        config = json.loads(content)
        if name.startswith("examples/model.") and (
            set(config) - {"endpoint", "model", "apiKeyEnv", "timeoutSeconds"} or
            urlsplit(config["endpoint"]).hostname not in {"api.example.com", "127.0.0.1"} or
            config["apiKeyEnv"] not in ("", "CONVO_MODEL_KEY") or config["model"] != "your-model"
        ):
            raise ValueError(f"Only a sample model configuration may ship: {name}")
    if name.endswith(".cmd") or name in {"src/main.rs", "index.html", "assets/convo.rc", "examples/mcp.json"}:
        if "skyview" in content.lower():
            raise ValueError(f"Obsolete product name in {name}")
    if name in {"README.md", "README.en.md", "docs/MANUAL.md", "docs/RELEASE_NOTES.md",
                "index.html", "使用手册.html", "开始使用.txt", "src/main.rs"}:
        if SLOGAN not in content or "聊一次，反复用" not in content:
            raise ValueError(f"Missing Convo tagline in {name}")


def check_binary_paths(exe):
    """Cover native Windows and forward-slash forms in Rust and resource strings."""
    data = exe.read_bytes().lower()
    for directory in (str(ROOT), os.environ.get("USERPROFILE"), os.environ.get("CARGO_HOME")):
        if not directory or len(directory) < 5:
            continue
        for path in (directory, directory.replace("\\", "/")):
            if any(path.encode(encoding).lower() in data for encoding in ("utf-8", "utf-16-le")):
                raise ValueError("Private build path in executable. Rebuild using scripts/build.ps1.")


def check_public(root=ROOT):
    names = source_names(root)
    if sha(root / "LICENSE") != LICENSE_SHA256:
        raise ValueError("Expected the complete GNU AGPL v3 text with LF line endings")
    package = tomllib.loads((root / "Cargo.toml").read_text("utf-8"))["package"]
    version = package["version"]
    if package["name"] != "convo" or package["license"] != SPDX or SLOGAN not in package["description"]:
        raise ValueError("Unexpected Cargo package identity")
    resources = (root / "assets/convo.rc").read_text("utf-8")
    keys = {"FileVersion": version, "ProductVersion": version, "ProductName": "Convo", "OriginalFilename": "Convo.exe"}
    for key, value in keys.items():
        if f'VALUE "{key}", "{value}\\0"' not in resources:
            raise ValueError(f"Verify {key} in assets/convo.rc")
    for key in ("FILEVERSION", "PRODUCTVERSION"):
        if f"{key} {version.replace('.', ',')},0" not in resources.splitlines():
            raise ValueError(f"Verify {key} in assets/convo.rc")
    for name in names:
        if name.endswith((".ico", ".png")):
            continue
        content = (root / name).read_text("utf-8-sig")
        check_text(name, content)
        if name.endswith(".md"):
            check_links(name, content, PUBLIC if name in PUBLIC else names)
    print(f"PASS Convo {version} · {SPDX} · {len(names)} reviewed source files · {len(PUBLIC)} portable resources")
    return names


if __name__ == "__main__":
    check_public()
