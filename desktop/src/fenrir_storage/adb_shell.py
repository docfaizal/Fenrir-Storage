"""Binary shell-v2 streams through the ADB server already selected by the CLI."""

import io
import os
import socket
import struct
import threading
from contextlib import contextmanager, suppress

from .archive import BUF, Failure
from .jobs import interruptible

_HEADER = struct.Struct("<BI")
_STDIN, _STDOUT, _STDERR, _EXIT, _CLOSE_STDIN = range(5)
_SEND_SIZE = 64 * 1024 - _HEADER.size
_MAX_FRAME = 4 * BUF


def server_address():
    spec = os.environ.get("ADB_SERVER_SOCKET")
    if not spec:
        host = os.environ.get("ANDROID_ADB_SERVER_ADDRESS", "127.0.0.1")
        port = os.environ.get("ANDROID_ADB_SERVER_PORT", "5037")
        return host, int(port)
    if not spec.startswith("tcp:"):
        raise Failure("Windows binary transfers require a TCP ADB server socket.")
    host, separator, port = spec[4:].rpartition(":")
    return (host.strip("[]") or "127.0.0.1", int(port)) if separator else ("127.0.0.1", int(port))


def _read(wire, size):
    data = wire.read(size)
    if len(data) != size:
        raise Failure("ADB stream closed without a complete remote exit status.")
    return data


def _request(connection, wire, command):
    message = command.encode("utf-8")
    if len(message) > 0xffff:
        raise Failure("ADB service request is too long.")
    connection.sendall(f"{len(message):04x}".encode() + message)
    status = _read(wire, 4)
    if status == b"OKAY":
        return
    if status == b"FAIL":
        size = int(_read(wire, 4), 16)
        raise Failure(_read(wire, size).decode("utf-8", "replace"))
    raise Failure("Unexpected reply from the ADB server.")


def _send(connection, kind, data=b""):
    connection.sendall(_HEADER.pack(kind, len(data)))
    if data:
        connection.sendall(data)


class _Output(io.RawIOBase):
    def __init__(self, wire):
        super().__init__()
        self.wire = wire
        self.pending = memoryview(b"")
        self.stderr = bytearray()
        self.finished = False

    def readable(self):
        return True

    def readinto(self, buffer):
        while not self.pending and not self.finished:
            kind, size = _HEADER.unpack(_read(self.wire, _HEADER.size))
            if size > _MAX_FRAME:
                raise Failure("ADB returned an oversized shell frame.")
            data = _read(self.wire, size)
            if kind == _STDOUT:
                self.pending = memoryview(data)
            elif kind == _STDERR:
                self.stderr.extend(data[:max(16_384 - len(self.stderr), 0)])
            elif kind == _EXIT and size == 1:
                self.finished = True
                if data[0] or self.stderr:
                    detail = self.stderr.decode("utf-8", "replace").strip()
                    raise Failure(f"ADB stream failed ({data[0]})" + (f": {detail}" if detail else ""))
            else:
                raise Failure("ADB returned an unexpected shell frame.")
        length = min(len(buffer), len(self.pending))
        buffer[:length] = self.pending[:length]
        self.pending = self.pending[length:]
        return length


class _Input:
    def __init__(self, connection, output):
        self.connection = connection
        self.output = output
        self.error = None
        self.reader = threading.Thread(target=self._drain, daemon=True)

    def _drain(self):
        try:
            while self.output.read(BUF):
                pass
        except (Failure, OSError) as error:
            self.error = error
            with suppress(OSError):
                self.connection.shutdown(socket.SHUT_RDWR)

    def write(self, data):
        view = memoryview(data)
        try:
            for offset in range(0, len(view), _SEND_SIZE):
                _send(self.connection, _STDIN, view[offset:offset + _SEND_SIZE])
        except OSError:
            if self.error:
                raise self.error
            raise
        return len(view)

    def finish(self):
        try:
            _send(self.connection, _CLOSE_STDIN)
        except OSError:
            if self.error:
                raise self.error
            raise
        self.reader.join(60)
        if self.reader.is_alive():
            raise Failure("The remote ADB command did not exit after receiving stdin.")
        if self.error:
            raise self.error

    def close(self):
        if self.reader.is_alive():
            with suppress(OSError):
                self.connection.shutdown(socket.SHUT_RDWR)
            self.reader.join(5)


@contextmanager
def stream(serial, command, *, write=False):
    with socket.create_connection(server_address(), timeout=60) as connection:
        with interruptible(lambda: connection.shutdown(socket.SHUT_RDWR)), connection.makefile("rb") as wire:
            _request(connection, wire, f"host:transport:{serial}")
            _request(connection, wire, f"shell,v2,raw:{command}")
            with io.BufferedReader(_Output(wire), buffer_size=BUF) as output:
                if not write:
                    _send(connection, _CLOSE_STDIN)
                    yield output
                    while output.read(BUF):
                        pass
                    return
                writer = _Input(connection, output)
                writer.reader.start()
                try:
                    yield writer
                    writer.finish()
                finally:
                    writer.close()
