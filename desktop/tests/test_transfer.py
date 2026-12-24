import json
import os
import shutil
import tarfile
import tempfile
import unittest
from contextlib import ExitStack, redirect_stderr, redirect_stdout
from io import BytesIO, StringIO
from pathlib import Path
from unittest.mock import patch

from fenrir_storage import main
from fenrir_storage.archive import (
    Failure, counts, digest, filename, inspect_archive, portable, verify_archive,
)

FIXED_TIME = 1_730_000_000_123_456_789


class ArchiveTests(unittest.TestCase):
    def test_legacy_archive_and_digest(self):
        with tempfile.TemporaryDirectory() as temp:
            path = Path(temp) / filename("DCIM")
            with tarfile.open(path, "w:") as archive:
                directory = tarfile.TarInfo("./DCIM")
                directory.type = tarfile.DIRTYPE
                archive.addfile(directory)
                media = tarfile.TarInfo("./DCIM/a.jpg")
                media.size = 3
                archive.addfile(media, BytesIO(b"abc"))
            entries = inspect_archive(path, "DCIM", hash_files=True)
            data = {"format": 1, "selected": "DCIM", "archive_bytes": path.stat().st_size,
                    "sha256": digest(path), "counts": counts(entries)}
            self.assertEqual(verify_archive(path, data, True), entries)
            with path.open("r+b") as archive:
                archive.seek(1024)
                archive.write(b"x")
            with self.assertRaisesRegex(Failure, "SHA-256"):
                verify_archive(path, data)

    def test_rejects_unsafe_archive_entries(self):
        with tempfile.TemporaryDirectory() as temp:
            for bad_name, link in (("DCIM/../../escape", False), ("DCIM/symlink", True)):
                with self.subTest(bad_name=bad_name):
                    path = Path(temp) / "bad.tar"
                    with tarfile.open(path, "w:") as archive:
                        bad = tarfile.TarInfo(bad_name)
                        if link:
                            bad.type = tarfile.SYMTYPE
                            bad.linkname = "/outside"
                        archive.addfile(bad)
                    with self.assertRaises(Failure):
                        inspect_archive(path, "DCIM")

    def test_direct_mode_rejects_windows_aliases(self):
        for paths in (["DCIM/A.jpg", "DCIM/a.jpg"], ["DCIM/NUL"], ["DCIM/a:b"]):
            with self.subTest(paths=paths), self.assertRaises(Failure):
                portable(paths)

    def test_doctor_uses_host_adb_and_reports_errors(self):
        for outcome, expected in ((b"Android Debug Bridge\n", 0), (FileNotFoundError("missing ADB"), 1),
                                  (Failure("ADB exited with status 1"), 1)):
            with self.subTest(outcome=outcome), redirect_stdout(StringIO()), redirect_stderr(StringIO()):
                with patch("fenrir_storage.run") as command:
                    if isinstance(outcome, Exception):
                        command.side_effect = outcome
                    else:
                        command.return_value = outcome
                    self.assertEqual(main(["doctor", "--adb", "fake-adb"]), expected)
                    command.assert_called_once_with(["fake-adb", "version"])


@unittest.skipUnless(os.name == "posix" and all(shutil.which(cmd) for cmd in
                     ("sh", "find", "stat", "tar", "sha256sum", "touch")), "Needs POSIX fixture tools")
class SimulatedAdbTests(unittest.TestCase):
    def setUp(self):
        stack = ExitStack()
        self.addCleanup(stack.close)
        self.tmp = Path(stack.enter_context(tempfile.TemporaryDirectory(prefix="fenrir-fixture-")))
        self.shared = self.tmp / "shared"
        self.output = self.tmp / "backup"
        self.shared.mkdir()
        self.adb = self.tmp / "adb"
        self.adb.write_bytes(Path(__file__).with_name("fake_adb.py").read_bytes().replace(b"\r\n", b"\n"))
        self.adb.chmod(0o755)
        for module in ("device", "transfer"):
            for base in ("BASE", "ROOT_BASE"):
                stack.enter_context(patch(f"fenrir_storage.{module}.{base}", self.shared.as_posix()))

    def invoke(self, action, *args, status=0):
        command = [action, "--output", str(self.output), *args]
        if action in ("backup", "restore"):
            command.extend(["--adb", str(self.adb), "--serial", "127.0.0.1:5555"])
        with redirect_stdout(StringIO()) as out, redirect_stderr(StringIO()) as errors:
            result = main(command)
        self.assertEqual(result, status, out.getvalue() + errors.getvalue())
        return out.getvalue() + errors.getvalue()

    def fixture(self, folder, name="scene '1'.jpg"):
        target = self.shared / folder / name
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes((b"Exif\x00\x00XMP\x00video\xff" * 92_000) + b"end")
        os.utime(target, ns=(FIXED_TIME, FIXED_TIME))
        return target

    def test_tar_root_selective_timestamp_and_resume(self):
        fixture = self.fixture("DCIM/Camera", "a\nb.jpg")
        self.fixture("DCIM/Screenshots")
        (self.shared / "DCIM/Camera/empty").mkdir()
        self.invoke("backup", "--select", "DCIM", "--root", "--verify-source", "--media-store")
        output = self.invoke("backup", "--select", "DCIM", "--root", "--resume")
        self.assertIn("Reused verified archive", output)
        manifest = json.loads((self.output / (filename("DCIM") + ".json")).read_text(encoding="utf-8"))
        self.assertEqual(manifest["mtime_ns"]["DCIM/Camera/a\nb.jpg"], fixture.stat().st_mtime_ns)
        self.assertIn("date_added", manifest["media_store"]["rows"])
        (self.shared / "restore").mkdir()
        self.invoke("restore", "--select", "DCIM/Camera", "--destination", "restore", "--dry-run")
        self.assertEqual(list((self.shared / "restore").iterdir()), [])
        self.invoke("restore", "--select", "DCIM/Camera", "--destination", "restore", "--verify-restored")
        restored = self.shared / "restore/DCIM/Camera" / fixture.name
        self.assertEqual(restored.stat().st_mtime_ns, fixture.stat().st_mtime_ns)
        self.assertEqual(digest(restored), digest(fixture))
        self.assertTrue((restored.parent / "empty").is_dir())
        self.assertFalse((self.shared / "restore/DCIM/Screenshots").exists())
        self.invoke("restore", "--select", "DCIM/Camera", "--destination", "restore", "--resume")
        self.assertFalse(list((self.shared / "restore").glob(".fenrir-*")))

    def test_hybrid_and_explicit_overwrite(self):
        direct_file = self.fixture("FrostBackup/Folder")
        self.fixture("DCIM")
        self.invoke("backup", "--select", "DCIM", "FrostBackup", "--mode", "hybrid")
        for folder, mode in (("DCIM", "tar"), ("FrostBackup", "direct")):
            meta = json.loads((self.output / (filename(folder) + ".json")).read_text(encoding="utf-8"))
            self.assertEqual(meta["mode"], mode)
        restored = self.shared / "restore/FrostBackup/Folder" / direct_file.name
        restored.parent.mkdir(parents=True)
        restored.write_bytes(b"keep this file")
        self.invoke("restore", "--mode", "hybrid", "--destination", "restore", status=1)
        self.assertEqual(restored.read_bytes(), b"keep this file")
        self.assertFalse((self.shared / "restore/DCIM").exists())
        self.invoke("restore", "--mode", "hybrid", "--destination", "restore", "--overwrite", "--verify-restored")
        self.assertEqual(digest(restored), digest(direct_file))
        self.assertEqual(restored.stat().st_mtime_ns, direct_file.stat().st_mtime_ns)

    def test_failed_transfer_does_not_publish(self):
        self.fixture("DCIM")
        with patch.dict(os.environ, {"FENRIR_FAKE_TAR_EXIT": "1"}):
            self.invoke("backup", "--select", "DCIM", status=1)
        self.assertFalse(list(self.output.glob("ds_*")))
        self.invoke("backup", "--select", "DCIM", "--resume")
        (self.shared / "restore").mkdir()
        with patch.dict(os.environ, {"FENRIR_FAKE_TAR_EXIT": "1"}):
            self.invoke("restore", "--destination", "restore", status=1)
        self.assertEqual(list((self.shared / "restore").iterdir()), [])

    def test_symlink_destination_is_rejected(self):
        self.fixture("DCIM")
        self.invoke("backup", "--select", "DCIM")
        elsewhere = self.tmp / "elsewhere"
        elsewhere.mkdir()
        destination = self.shared / "restore"
        destination.mkdir()
        (destination / "DCIM").symlink_to(elsewhere, target_is_directory=True)
        self.invoke("restore", "--destination", "restore", "--overwrite", status=1)
        self.assertEqual(list(elsewhere.iterdir()), [])

    def test_push_selected_local_folders_and_protect_existing_files(self):
        first = self.tmp / "local" / "First" / "nested" / "binary.bin"
        second = self.tmp / "local" / "Second" / "media.jpg"
        for source, data in ((first, bytes(range(256)) * 4097), (second, b"Exif\0\0synthetic")):
            source.parent.mkdir(parents=True)
            source.write_bytes(data)
            os.utime(source, ns=(FIXED_TIME, FIXED_TIME))
        for mode in ("tar", "direct"):
            with self.subTest(mode=mode):
                destination = self.shared / mode
                destination.mkdir()
                args = ["push", "--adb", str(self.adb), "--serial", "127.0.0.1:5555", "--mode", mode,
                        "--source", str(first.parents[1]), str(second.parent), "--destination", mode,
                        "--verify-restored"]
                with redirect_stdout(StringIO()), redirect_stderr(StringIO()):
                    self.assertEqual(main([*args, "--dry-run"]), 0)
                    self.assertEqual(list(destination.iterdir()), [])
                    self.assertEqual(main(args), 0)
                    self.assertEqual(main(args), 1)
                for source in (first, second):
                    restored = destination / source.relative_to(self.tmp / "local")
                    self.assertEqual(digest(source), digest(restored))
                    self.assertEqual(source.stat().st_mtime_ns, restored.stat().st_mtime_ns)
