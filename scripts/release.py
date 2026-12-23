"""Assemble the verified Windows binary, offline preview, examples and notices."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import zipfile

from build_identity import RELEASE, check_build, sha, source_fingerprint
from check_public import PUBLIC, SPDX, check_binary_paths, check_public
from source_archives import (BUNDLE, DEPENDENCIES, SOURCE, SUMS, checksums, dependency_zip,
                             verify_release_set, verify_source, write_archive)

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"


def sync_extracted(destination, files):
    """Update an existing, unpacked sibling of the ZIP without clobbering edits."""
    folder = destination / "Convo"
    if not folder.exists():
        return
    manifest = folder / "SHA256SUMS.txt"
    if folder.resolve(strict=True) != folder or manifest.resolve(strict=True) != manifest:
        raise ValueError(f"Unexpected extracted directory or manifest: {folder}")
    previous = {}
    for entry in manifest.read_text("utf-8").splitlines():
        checksum, name = entry.split("  ", 1)
        previous[name] = checksum
    # Iterate our allowlist only, never paths supplied by the older package.
    changes = []
    for source in files:
        name = source.relative_to(destination).as_posix()
        target = folder / name
        if target.resolve() != target:
            raise ValueError(f"Unexpected link in extracted package: {target}")
        if target.exists() and target != manifest:
            current = sha(target)
            if current == sha(source):
                continue
            if current != previous.get(name):
                raise ValueError(f"Preserving locally modified file: {target}")
        changes.append((source, target))
    for source, target in changes:
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        assert sha(target) == sha(source)
    print("Synchronized", len(changes), "files in", folder)


def cargo_metadata(target=None):
    env = os.environ.copy()
    private = ROOT / ".local" / "cache"
    if (private / "config.toml").is_file():
        env["CARGO_HOME"] = str(private)
    env["PATH"] = str(Path.home()/".cargo/bin") + os.pathsep + env["PATH"]
    if not target:
        rustc = subprocess.check_output(["rustc", "-vV"], env=env, cwd=ROOT, text=True)
        target = next(line.split()[1] for line in rustc.splitlines() if line.startswith("host: "))
    if not target.startswith("x86_64-pc-windows-"):
        raise ValueError("Use --metadata with Cargo metadata for your actual Windows x64 target")
    return json.loads(subprocess.check_output(
        ["cargo", "metadata", "--locked", "--offline", "--format-version", "1",
         "--filter-platform", target], env=env, cwd=ROOT))


def notices(metadata):
    packages = sorted((p for p in metadata["packages"] if p["source"]), key=lambda p: (p["name"], p["version"]))
    names = {p["name"]: Path(p["manifest_path"]).parent for p in packages}
    apache = next(names["serde"].glob("LICENSE-APACHE*"))
    mit_text = (ROOT / "notices/taffy-0.16.1.txt").read_text("utf-8")
    texts = {}
    index = ["Convo · Windows x64 · dependency notices\n",
             "The following packages appear in the Cargo build graph for this target. The graph",
             "also includes build-time tools. See each package for its terms and source.",
             "Unmodified crate sources are in Convo-dependencies.zip, offered beside the Windows ZIP.",
             "React, React DOM, htm and Zod are included with their own notices in index.html.",
             "The unmodified source for option-ext 0.2.0 under MPL 2.0 is available at",
             "https://crates.io/api/v1/crates/option-ext/0.2.0/download",
             "and is also supplied in notices/option-ext-0.2.0.crate.\n"]
    for package in packages:
        name = package["name"]
        version = package["version"]
        base = Path(package["manifest_path"]).parent
        files = sorted(p for p in base.iterdir() if p.is_file() and p.name.upper().startswith(
                       ("LICENSE", "COPYING", "NOTICE", "COPYRIGHT", "LICENCE")))
        if name.startswith("rust-i18n-") and not files:
            files = [names["rust-i18n"] / "LICENSE"]
        if name == "taffy" and not files:
            files = [ROOT / "notices" / f"taffy-{version}.txt"]
        if "Apache-2.0" in (package["license"] or "") and (
                not files or all("LUCIDE" in p.name.upper() for p in files)):
            files.append(apache)
        payloads = [p.read_text("utf-8", errors="replace").strip() for p in files]
        if name == "seahash" and not files:
            payloads = ["SeaHash · MIT License\nAuthors listed in Cargo.toml: " +
                        ", ".join(package["authors"]) + "\n\n" + mit_text[mit_text.index("Permission is hereby"):]]
        if not payloads:
            raise ValueError(f"License text required for {name} {version}")
        refs = [texts.setdefault(text, len(texts) + 1) for text in payloads]
        index.append(f"{name} {version}   {package['license']}   {', '.join('['+str(n)+']' for n in refs)}")
        index.append(f"  https://crates.io/crates/{name}/{version}")
    for text, number in texts.items():
        index.extend(["", "="*72, f"[{number}]", text])
    return "\n".join(index) + "\n"


def main():
    cli = argparse.ArgumentParser()
    cli.add_argument("--metadata", type=Path, help="previously collected cargo metadata, in JSON")
    cli.add_argument("--exe", type=Path, default=RELEASE)
    cli.add_argument("--out-dir", type=Path, default=DIST,
                     help="output directory for the portable files and ZIP (default: dist)")
    cli.add_argument("--sync-extracted", action="store_true",
                     help="also refresh an existing Convo subfolder after checking its previous manifest")
    opts = cli.parse_args()
    destination = opts.out_dir.resolve()
    if not __debug__:
        cli.error("Package verification requires Python assertions to be enabled")
    names = check_public()
    if destination == ROOT or ROOT.is_relative_to(destination):
        cli.error("Choose a dedicated package directory")
    opts.exe = opts.exe.resolve(strict=True)
    expected = check_build(opts.exe)
    check_binary_paths(opts.exe)
    digest = sha(opts.exe)
    print("Packaging", expected, opts.exe, "SHA256", digest, flush=True)
    version = subprocess.check_output([opts.exe, "--version"], text=True, timeout=8).strip()
    info = json.loads(subprocess.check_output([opts.exe, "--build-info"], timeout=8))
    if info["sourceFingerprint"] != source_fingerprint() or not info["target"].startswith("x86_64-pc-windows-"):
        raise ValueError("Rebuild Convo for Windows x64 from current sources before packaging")
    print("Verified source fingerprint", info["sourceFingerprint"], info["target"])
    if version != expected or info.get("product") != "Convo" or info.get("license") != SPDX:
        raise ValueError(f"Expected {expected} under {SPDX}, got {version} {info}")
    if subprocess.check_output([opts.exe, "--license"], timeout=8) != (ROOT / "LICENSE").read_bytes():
        raise ValueError("Embedded license differs from LICENSE")
    subprocess.run([sys.executable, ROOT/"scripts/pack_manual.py", "--check"], check=True)
    subprocess.run([sys.executable, ROOT/"scripts/pack_web.py", "--check"], check=True)
    for sample in ("feedback.ndjson","tool-form.ndjson"):
        validated = subprocess.run([opts.exe.resolve(), "--file", ROOT / "examples" / sample, "--validate"],
                                   check=True, stdout=subprocess.PIPE, timeout=8)
        assert json.loads(validated.stdout)["errors"] == 0
    destination.mkdir(exist_ok=True, parents=True)
    files = []

    def copy(src, relative):
        target = destination / relative
        target.parent.mkdir(exist_ok=True, parents=True)
        if not target.is_file() or sha(target) != sha(src):
            shutil.copyfile(src, target)
        assert sha(target) == sha(src)
        files.append(target)

    if opts.metadata:
        metadata = json.loads(opts.metadata.read_text("utf-8-sig"))
    else:
        metadata = cargo_metadata(info["target"])
    cargo = next(p for p in metadata["packages"] if p["name"] == "convo")
    if version != "Convo " + cargo["version"]:
        raise ValueError(f"Build version mismatch: {version}")
    for plugin in (name for name in PUBLIC if name.endswith(".convo.json")):
        subprocess.run([opts.exe.resolve(), "--validate-plugin", ROOT / plugin], check=True, timeout=8)
    source = destination / SOURCE
    write_archive(source, "Convo", {name: ROOT / name for name in names})
    print("PASS", verify_source(source), "files in project source ZIP")
    files.append(source)
    dependencies = destination / DEPENDENCIES
    option_ext = dependency_zip(dependencies, metadata, info)
    for filename in PUBLIC:
        copy(ROOT / filename, filename)
    copy(opts.exe, "Convo.exe")
    assert sha(destination / "Convo.exe") == digest, "Build changed during packaging"
    target = destination / "THIRD-PARTY-NOTICES.txt"
    target.write_text(notices(metadata), encoding="utf-8", newline="\n")
    files.append(target)
    copy(option_ext, "notices/" + option_ext.name)
    checksum = destination / "SHA256SUMS.txt"
    checksum.write_text(checksums(files, destination), "utf-8", newline="\n")
    files.append(checksum)
    bundle = destination / BUNDLE
    write_archive(bundle, "Convo", {file.relative_to(destination).as_posix(): file for file in files})
    with zipfile.ZipFile(bundle) as package:
        assert package.testzip() is None and len(package.namelist()) == len(files)
        for file in files:
            assert package.read("Convo/" + file.relative_to(destination).as_posix()) == file.read_bytes()
    (destination / SUMS).write_text(checksums([bundle, source, dependencies], destination), "utf-8", newline="\n")
    graph = {(p["name"], p["version"]) for p in metadata["packages"] if p["source"]}
    verify_release_set(destination, info, expected=graph)
    extracted = destination / "Convo/Convo.exe"
    if opts.sync_extracted:
        sync_extracted(destination, files)
    elif extracted.is_file() and sha(extracted) != digest:
        print(f"Warning: {extracted} differs from this build. Use --sync-extracted to update it.", file=sys.stderr)
    print("Convo", cargo["version"], "release", len(files), "files")
    print("EXE", sha(destination/"Convo.exe"))
    print((destination / SUMS).read_text("utf-8"), end="")


if __name__ == "__main__":
    main()
