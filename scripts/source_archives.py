"""Create and verify corresponding source archives without relying on a Git checkout."""
import hashlib
import json
from pathlib import Path
import tomllib
import zipfile

from build_identity import ROOT, sha
from check_public import source_names

BUNDLE = "Convo-Windows-x64.zip"
SOURCE = "Convo-source.zip"
DEPENDENCIES = "Convo-dependencies.zip"
SUMS = "RELEASE-SHA256.txt"
DEP_ROOT = "Convo-dependencies"
REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"


def checksums(paths, directory):
    return "".join(f"{sha(p)}  {p.relative_to(directory).as_posix()}\n" for p in sorted(paths))


def write_archive(path, prefix, entries, *, compressed=True):
    """Use portable names and fixed ZIP metadata. Never record local file times."""
    compression = zipfile.ZIP_DEFLATED if compressed else zipfile.ZIP_STORED
    with zipfile.ZipFile(path, "w") as archive:
        for name, source in sorted(entries.items()):
            info = zipfile.ZipInfo(f"{prefix}/{name}")
            info.create_system = 3
            info.external_attr = 0o100644 << 16
            data = source if isinstance(source, bytes) else source.read_bytes()
            archive.writestr(info, data, compress_type=compression, compresslevel=7 if compressed else None)


def check_members(archive, expected):
    names = archive.namelist()
    if len(names) != len(expected) or set(names) != set(expected):
        raise ValueError(f"Unexpected or missing members in {archive.filename}")


def verify_source(path, root=ROOT):
    names = source_names(root)
    with zipfile.ZipFile(path) as archive:
        check_members(archive, [f"Convo/{name}" for name in names])
        for name in names:
            if archive.read(f"Convo/{name}") != (root / name).read_bytes():
                raise ValueError(f"Source mismatch for {name}")
    return len(names)


def locked_crates(root=ROOT):
    lock = tomllib.loads((root / "Cargo.lock").read_text("utf-8"))
    return {(p["name"], p["version"]): p["checksum"] for p in lock["package"]
            if p.get("source") == REGISTRY}


def dependency_zip(path, metadata, info):
    locked = locked_crates()
    records, entries = [], {}
    for package in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        name, version = package["name"], package["version"]
        if name == "convo" and not package["source"]:
            continue
        if package["source"] != REGISTRY or (name, version) not in locked:
            raise ValueError(f"Review non-registry or unlocked dependency {name} {version}")
        folder = Path(package["manifest_path"]).parent
        filename = f"{name}-{version}.crate"
        archive = folder.parents[2] / "cache" / folder.parent.name / filename
        digest = locked[name, version]
        if not archive.is_file() or sha(archive) != digest:
            raise ValueError(f"Missing or mismatched {filename} in Cargo cache")
        entries[f"crates/{filename}"] = archive
        records.append({"name": name, "version": version, "license": package["license"],
                        "sha256": digest, "source": f"https://crates.io/api/v1/crates/{name}/{version}/download"})
    manifest = {"product": info["product"], "version": info["version"], "target": info["target"],
                "sourceFingerprint": info["sourceFingerprint"], "packages": records}
    entries["manifest.json"] = (json.dumps(manifest, indent=2, ensure_ascii=False) + "\n").encode()
    entries["README.txt"] = (
        "Convo - Windows build dependencies\n\n"
        "These are unmodified crate archives for the selected Cargo target, including build tools.\n"
        "See manifest.json for the versions, upstream links, declared licenses and Cargo.lock checksums.\n"
        "Extract each .crate as a gzip-compressed tar archive to inspect its source and license files.\n"
        "Individual packages retain their own terms. See THIRD-PARTY-NOTICES.txt in the Windows ZIP.\n"
        "Get Convo-source.zip from the same release for the project source and build instructions.\n"
    ).encode()
    write_archive(path, DEP_ROOT, entries, compressed=False)
    return entries["crates/option-ext-0.2.0.crate"]


def verify_dependencies(path, info, *, expected=None):
    locked = locked_crates()
    with zipfile.ZipFile(path) as archive:
        manifest = json.loads(archive.read(f"{DEP_ROOT}/manifest.json"))
        for key in ("product", "version", "target", "sourceFingerprint"):
            if manifest[key] != info[key]:
                raise ValueError(f"Dependency archive has wrong {key}")
        packages = manifest["packages"]
        ids = {(p["name"], p["version"]) for p in packages}
        if not ids or len(ids) != len(packages) or (expected is not None and ids != expected):
            raise ValueError("Unexpected dependency graph")
        members = [f"{DEP_ROOT}/README.txt", f"{DEP_ROOT}/manifest.json"]
        for package in packages:
            name, version = package["name"], package["version"]
            member = f"{DEP_ROOT}/crates/{name}-{version}.crate"
            members.append(member)
            digest = hashlib.sha256(archive.read(member)).hexdigest()
            if digest != locked.get((name, version)) or digest != package["sha256"]:
                raise ValueError(f"Wrong dependency archive: {member}")
        check_members(archive, members)
        archive.read(members[0])
    return len(ids)


def verify_release_set(directory, info, *, expected=None):
    """Check the three sibling downloads when reviewing an entire release."""
    contents = checksums([directory / n for n in (BUNDLE, SOURCE, DEPENDENCIES)], directory)
    if (directory / SUMS).read_text("utf-8") != contents:
        raise ValueError("Release digest list does not match archive contents")
    with zipfile.ZipFile(directory / BUNDLE) as archive:
        if archive.read("Convo/" + SOURCE) != (directory / SOURCE).read_bytes():
            raise ValueError("The bundled and standalone project sources differ")
    count = verify_dependencies(directory / DEPENDENCIES, info, expected=expected)
    print("PASS release archives and", count, "locked crate sources")
