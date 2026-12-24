import hashlib
import tempfile
import threading
import unittest
from pathlib import Path
from unittest.mock import Mock, call

from fenrir_storage.archive import Entry, Failure
from fenrir_storage.jobs import Job, interruptible
from fenrir_storage.push import local_inventory
from fenrir_storage.transfer import verify_and_publish


class PublishTests(unittest.TestCase):
    def setUp(self):
        self.file = Entry(False, 42, 1_730_000_000_123_456_789, "unit-checksum")
        self.directory = Entry(True, 0, 1_730_000_000_987_654_321)
        self.entries = {"Album": self.directory, "Album/file.bin": self.file}
        self.device = Mock()

    def test_stamps_final_paths_after_final_readback(self):
        self.device.publish.return_value = {"Album": self.directory}
        verify_and_publish(self.device, "/stage", "/dest", self.entries, ["Album"], False, False, True)
        self.assertEqual(self.device.mock_calls, [
            call.hashes("/stage", self.entries),
            call.publish("/stage", "/dest", self.entries, ["Album"], False, False),
            call.hashes("/dest", self.entries),
            call.stamp("/dest", self.entries),
            call.verify_times("/dest", self.entries),
        ])

    def test_failed_readback_does_not_stamp_corrupt_files(self):
        self.device.hashes.side_effect = [None, Failure("hash mismatch")]
        with self.assertRaisesRegex(Failure, "hash mismatch"):
            verify_and_publish(self.device, "/stage", "/dest", self.entries, ["Album"], False, False, True)
        self.device.stamp.assert_not_called()

    def test_existing_directory_timestamp_is_left_alone(self):
        self.device.publish.return_value = {}
        verify_and_publish(self.device, "/stage", "/dest", self.entries, ["Album"], False, True, False)
        self.device.stamp.assert_called_once_with("/dest", {"Album/file.bin": self.file})

    def test_inventory_records_hierarchy_bytes_and_source_timestamp(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp) / "Album"
            child = root / "Nested" / "file.bin"
            child.parent.mkdir(parents=True)
            payload = bytes(range(256))
            child.write_bytes(payload)
            roots, nodes = local_inventory([root])
            self.assertEqual(roots, [root])
            self.assertEqual(set(nodes), {"Album", "Album/Nested", "Album/Nested/file.bin"})
            self.assertEqual(nodes["Album/Nested/file.bin"][1],
                             Entry(False, len(payload), child.stat().st_mtime_ns, hashlib.sha256(payload).hexdigest()))

    def test_inventory_rejects_duplicate_folder_names(self):
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            for path in (root / "One/Album", root / "Two/Album"):
                path.mkdir(parents=True)
            with self.assertRaisesRegex(Failure, "distinct names"):
                local_inventory([root / "One/Album", root / "Two/Album"])


class JobTests(unittest.TestCase):
    def test_cancel_interrupts_active_work(self):
        job = Job(Mock())
        started = threading.Event()
        interrupted = threading.Event()
        stopped = threading.Event()

        def work():
            with interruptible(interrupted.set):
                started.set()
                self.assertTrue(interrupted.wait(5))

        def runner():
            try:
                job.run(work)
            except KeyboardInterrupt:
                stopped.set()

        thread = threading.Thread(target=runner)
        thread.start()
        self.assertTrue(started.wait(5))
        job.cancel()
        thread.join(5)
        self.assertTrue(stopped.is_set())
        self.assertFalse(thread.is_alive())
