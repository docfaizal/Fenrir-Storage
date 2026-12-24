import socket
import struct
import unittest
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
from unittest.mock import patch

from fenrir_storage import adb_shell
from fenrir_storage.archive import Failure


def frame(kind, data):
    return struct.pack("<BI", kind, len(data)) + data


def read_frame(wire):
    kind, length = struct.unpack("<BI", wire.read(5))
    return kind, wire.read(length)


class AdbShellTests(unittest.TestCase):
    @contextmanager
    def server(self, handler):
        with socket.socket() as listener, ThreadPoolExecutor(max_workers=1) as worker:
            listener.bind(("127.0.0.1", 0))
            listener.listen()
            listener.settimeout(5)

            def remote():
                connection, _ = listener.accept()
                with connection, connection.makefile("rb") as wire:
                    connection.settimeout(5)
                    for expected in (b"host:transport:unit-device", b"shell,v2,raw:unit-command"):
                        length = int(wire.read(4), 16)
                        self.assertEqual(wire.read(length), expected)
                        connection.sendall(b"OKAY")
                    handler(connection, wire)

            future = worker.submit(remote)
            with patch.object(adb_shell, "server_address", return_value=listener.getsockname()):
                yield
            future.result(timeout=5)

    def test_reads_binary_data_across_split_frames(self):
        payload = bytes(range(256)) * 1024

        def remote(connection, wire):
            self.assertEqual(read_frame(wire), (4, b""))
            response = frame(1, payload[:111]) + frame(1, payload[111:]) + frame(3, b"\0")
            for offset in range(0, len(response), 173):
                connection.sendall(response[offset:offset + 173])

        with self.server(remote), adb_shell.stream("unit-device", "unit-command") as source:
            self.assertEqual(source.read(123) + source.read(), payload)

    def test_writes_binary_data_and_requires_remote_success(self):
        payload = bytes(range(256)) * 1024

        def remote(connection, wire):
            received = bytearray()
            while True:
                kind, block = read_frame(wire)
                if kind == 4:
                    break
                self.assertEqual(kind, 0)
                received.extend(block)
            self.assertEqual(received, payload)
            connection.sendall(frame(3, b"\0"))

        with self.server(remote), adb_shell.stream("unit-device", "unit-command", write=True) as output:
            self.assertEqual(output.write(payload), len(payload))

    def test_remote_stderr_and_status_are_not_archive_bytes(self):
        def remote(connection, wire):
            self.assertEqual(read_frame(wire), (4, b""))
            connection.sendall(frame(1, b"part of archive") + frame(2, b"tar failed") + frame(3, b"\x07"))

        with self.server(remote), self.assertRaisesRegex(Failure, r"7.*tar failed"):
            with adb_shell.stream("unit-device", "unit-command") as source:
                self.assertEqual(source.read(15), b"part of archive")

    def test_missing_exit_frame_fails_transfer(self):
        def remote(connection, wire):
            self.assertEqual(read_frame(wire), (4, b""))
            connection.sendall(frame(1, b"partial"))

        with self.server(remote), self.assertRaisesRegex(Failure, "exit status"):
            with adb_shell.stream("unit-device", "unit-command") as source:
                source.read()
