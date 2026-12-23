"""Check release guards using inert files. No Windows program is executed."""
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "scripts"))
from build_identity import check_binary, check_fingerprint, sha, source_fingerprint
from check_public import check_binary_paths, check_links, check_text, safe_file
from release import sync_extracted
from source_archives import write_archive, verify_source, verify_dependencies


class DistributionTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name).resolve()
        self.extracted = self.folder / "Convo"
        self.extracted.mkdir()
        self.selected = self.folder / "Convo.exe"
        self.copy = self.extracted / self.selected.name
        self.selected.write_bytes(b"reference fixture")
        self.copy.write_bytes(self.selected.read_bytes())

    def test_wrong_directory_and_wrong_content_are_rejected_before_launch(self):
        with patch.dict(os.environ, CONVO_TEST_EXE=str(self.selected),
                        CONVO_TEST_SHA256=sha(self.selected)):
            self.assertEqual(check_binary(self.selected), self.selected)
            with self.assertRaisesRegex(ValueError, "Wrong test path"):
                check_binary(self.copy)
            self.assertEqual(check_binary(self.copy, standalone_copy=True), self.copy)
            self.copy.write_bytes(b"mismatched standalone fixture")
            with self.assertRaisesRegex(ValueError, "Unexpected build"):
                check_binary(self.copy, standalone_copy=True)
            self.selected.write_bytes(b"mismatched release fixture")
            with self.assertRaisesRegex(ValueError, "Unexpected build"):
                check_binary(self.selected)

    def test_private_and_noncanonical_paths_never_enter_source_list(self):
        for name in ("../outside", "C:/profile", "src/../config", "src//file", "src\\file",
                     ".git/config", ".local/config", ".env.local", "db/notes.sqlite3-wal", "data.db",
                     "src/key.pfx", "src/key.pem", "build.exe", "CON.txt", "docs/name. ", "file:stream"):
            with self.subTest(name=name), self.assertRaises(ValueError):
                safe_file(self.folder, name)
        (self.folder / "README.md").write_text("fixture", "utf-8")
        self.assertEqual(safe_file(self.folder, "README.md"), self.folder / "README.md")

    def test_public_check_rejects_private_fixtures_and_missing_links(self):
        for content in ("sk-" + "a" * 25, "https://" + "login:secret@example.invalid", "-----BEGIN " + "PRIVATE KEY-----"):
            with self.assertRaisesRegex(ValueError, "possible credential"):
                check_text("fixture.md", content)
        with self.assertRaisesRegex(ValueError, "sample model"):
            check_text("examples/model.remote.json", '{"key": "fixture"}')
        allowed = {"docs/example.md", "README.md"}
        check_links("docs/example.md", "[Guide](../README.md)", allowed)
        with self.assertRaisesRegex(ValueError, "Broken"):
            check_links("docs/example.md", "[Guide](../private.txt)", allowed)
        with patch.dict(os.environ, USERPROFILE="private-user-folder"):
            for encoding in ("utf-8", "utf-16-le"):
                self.copy.write_bytes("Private-User-Folder".encode(encoding))
                with self.assertRaisesRegex(ValueError, "Private build path"):
                    check_binary_paths(self.copy)

    def test_project_zip_matches_sources_and_ignores_file_mtimes(self):
        source = self.folder / "sample.rs"
        source.write_bytes(b"source")
        path = self.folder / "release.zip"
        with patch("source_archives.source_names", return_value=["sample.rs"]):
            write_archive(path, "Convo", {"sample.rs": source})
            self.assertEqual(verify_source(path, self.folder), 1)
            before = sha(path)
            os.utime(source, (1, 1))
            write_archive(path, "Convo", {"sample.rs": source})
            self.assertEqual(before, sha(path))
            source.write_bytes(b"modified")
            with self.assertRaisesRegex(ValueError, "Source mismatch"):
                verify_source(path, self.folder)
            write_archive(path, "Convo", {"sample.rs": source, ".env": b"fixture"})
            with self.assertRaisesRegex(ValueError, "Unexpected"):
                verify_source(path, self.folder)

    def test_dependency_archive_must_match_both_manifest_and_lock(self):
        import json
        info = dict(product="Convo", version="0.0.1", target="test", sourceFingerprint="unit")
        digest = sha(self.copy)
        payload = dict(info, packages=[dict(name="sample", version="0", sha256=digest)])
        entries = {"manifest.json": json.dumps(payload).encode(), "README.txt": b"",
                   "crates/sample-0.crate": self.copy}
        path = self.folder / "deps.zip"
        with patch("source_archives.locked_crates", return_value={("sample", "0"): digest}):
            write_archive(path, "Convo-dependencies", entries, compressed=False)
            self.assertEqual(verify_dependencies(path, info), 1)
            with self.assertRaisesRegex(ValueError, "graph"):
                verify_dependencies(path, info, expected=set())
            self.copy.write_bytes(b"modified")
            write_archive(path, "Convo-dependencies", entries)
            with self.assertRaisesRegex(ValueError, "Wrong dependency"):
                verify_dependencies(path, info)

    def test_backdated_source_difference_is_detected_before_launch(self):
        for part in ("build.rs", "Cargo.toml", "Cargo.lock", "LICENSE", "src/main.rs", "src/ui/图表.rs",
                     "assets/scenes/example.ndjson", "plugins/starter.convo.json", "plugins/personal.convo.json"):
            item = self.folder/part
            item.parent.mkdir(parents=True, exist_ok=True)
            item.write_text(part, "utf-8")
        digest = source_fingerprint(self.folder)
        self.selected.write_bytes(b"fixture"+digest.encode("ascii"))
        self.assertEqual(check_fingerprint(self.selected, self.folder), digest)
        # Moving mtimes backwards must not make a different source tree match.
        for part in ("src/ui/图表.rs", "plugins/personal.convo.json", "Cargo.lock", "assets/scenes/example.ndjson"):
            item = self.folder/part
            item.write_text("changed", "utf-8")
            os.utime(item, (1, 1))
            with self.assertRaisesRegex(ValueError, "fingerprint mismatch"):
                check_fingerprint(self.selected, self.folder)
            item.write_text(part, "utf-8")
        (self.folder/"personal-note.txt").write_text("ignored", "utf-8")
        self.assertEqual(source_fingerprint(self.folder), digest)

    def test_extracted_sync_checks_edits_before_copying_and_preserves_other_files(self):
        manifest = self.folder / "SHA256SUMS.txt"
        plugin = self.folder / "starter.convo.json"
        local = self.extracted / plugin.name
        extra = self.extracted / "personal.convo.json"
        extra.write_text("other", "utf-8")
        local.write_text("original", "utf-8")
        previous = self.extracted / manifest.name
        previous.write_text(f"{sha(self.copy)}  Convo.exe\n{sha(local)}  {plugin.name}\n", "utf-8")
        self.selected.write_bytes(b"updated fixture")
        plugin.write_text("updated", "utf-8")
        manifest.write_text(f"{sha(self.selected)}  Convo.exe\n{sha(plugin)}  {plugin.name}\n", "utf-8")
        files = [self.selected, plugin, manifest]
        local.write_text("local change", "utf-8")
        with self.assertRaisesRegex(ValueError, "locally modified"):
            sync_extracted(self.folder, files)
        self.assertEqual(self.copy.read_bytes(), b"reference fixture")
        self.assertEqual(local.read_text("utf-8"), "local change")
        local.write_text("original", "utf-8")
        sync_extracted(self.folder, files)
        for file in files:
            self.assertEqual(sha(file), sha(self.extracted / file.name))
        self.assertEqual(extra.read_text("utf-8"), "other")


if __name__ == "__main__":
    unittest.main()
