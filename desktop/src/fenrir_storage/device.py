"""ADB transport. All restore commands run as the ordinary ADB shell user."""

import os
import re
import shlex
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
from contextlib import contextmanager
from datetime import datetime, timezone
from itertools import batched
from pathlib import Path

from . import adb_shell
from .archive import BUF, MAX_ENTRIES, NS, Entry, Failure, check_tree, copy_selection, parents, relpath
from .jobs import active_job, check_cancelled, finish_cleanup, interruptible, report

BASE = "/storage/emulated/0"
ROOT_BASE = "/data/media/0"
q = shlex.quote


def progress(label, count, start, total, final=False):
    rate = count / max(time.monotonic() - start, 0.001)
    eta = f" | ETA {max(total - count, 0) / rate:.0f}s" if rate and total else ""
    amount = f" / {total / 1e6:,.1f} MB" if total else ""
    message = f"{label}: {count / 1e6:,.1f} MB{amount} | {rate / 1e6:,.1f} MB/s{eta}"
    job = active_job()
    if job:
        job.notify("progress", (message, count / total if total else None))
        return
    print(f"\r{message}",
          end="\n" if final else "", file=sys.stderr, flush=True)


class TransferWriter:
    def __init__(self, output, label, total):
        self.output, self.label, self.total = output, label, total
        self.start = self.last = time.monotonic()
        self.count = 0

    def write(self, block):
        check_cancelled()
        count = self.output.write(block)
        self.count += count
        if time.monotonic() - self.last >= 0.5:
            progress(self.label, self.count, self.start, self.total)
            self.last = time.monotonic()
        return count

    def finish(self):
        progress(self.label, self.count, self.start, self.total, final=True)


def error_text(data):
    return data.decode("utf-8", "backslashreplace").strip()


def run(command, *, data=None, timeout=60, strict_stderr=False):
    check_cancelled()
    stdin = subprocess.DEVNULL if data is None else subprocess.PIPE
    with subprocess.Popen(command, stdin=stdin, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
        try:
            with interruptible(process.kill):
                stdout, stderr = process.communicate(data, timeout=timeout)
        except BaseException:
            if process.poll() is None:
                process.kill()
                process.wait(timeout=10)
            raise
        if process.returncode or (strict_stderr and stderr):
            raise Failure(error_text(stderr) or f"ADB exited with status {process.returncode}")
        return stdout


def read_name(stream):
    parts = bytearray()
    while len(parts) <= 16384:
        chunk = stream.peek(1024)
        if not chunk:
            break
        end = chunk.find(b"\0")
        if end >= 0:
            parts.extend(stream.read(end + 1)[:-1])
            return relpath(parts.decode("utf-8"))
        parts.extend(stream.read(len(chunk)))
    raise Failure("Invalid or overlong Android path in inventory.")


def stat_entry(line):
    mode, size, seconds, text = line.strip().split(b"|", 3)
    mode = int(mode, 16)
    directory = stat.S_ISDIR(mode)
    if not directory and not stat.S_ISREG(mode):
        raise Failure("Selection contains a symlink or special file.")
    sec = int(seconds)
    if sec >= 1 << 63:
        sec -= 1 << 64  # Toybox stat prints the epoch seconds as unsigned.
    fraction = re.search(rb"\.(\d{1,9})", text)
    timestamp = sec * NS + (int(fraction[1].ljust(9, b"0")) if fraction else 0)
    return Entry(directory, 0 if directory else int(size), timestamp)


def timestamp_text(nanos):
    seconds, fraction = divmod(nanos, NS)
    date = datetime.fromtimestamp(seconds, timezone.utc)
    return f"{date:%Y-%m-%dT%H:%M:%S}.{fraction:09d}Z"


def check_dirs(base, names):
    return "\n".join(f"test -d {q(base + '/' + name)} && test ! -L {q(base + '/' + name)} || exit 41"
                     for name in names)


class Device:
    def __init__(self, args):
        cmd = [args.adb] + (["-s", args.serial] if args.serial else [])
        self.serial = run(cmd + ["get-serialno"]).decode().strip()
        if not self.serial or self.serial == "unknown":
            raise Failure("No authorized device. Check adb devices.")
        self.cmd = [args.adb, "-s", self.serial]
        self.drop_to_shell = False
        if b"shell_v2" not in run(self.cmd + ["features"]).replace(b",", b" ").split():
            raise Failure("ADB shell_v2 required. Update Android Platform Tools.")
        if args.root and self.capture("id -u", root=True).strip() != b"0":
            raise Failure("Root unavailable. Authorize su or omit --root.")
        if getattr(args, "as_shell", False):
            self.drop_to_shell = self.capture("id -u").strip() == b"0"
            try:
                uid = self.capture("id -u").strip()
            except Failure as exc:
                raise Failure("Cannot drop to shell UID 2000 using KernelSU's no-new-privileges mode.") from exc
            if uid != b"2000":
                raise Failure("Shared-storage TAR writes require a verified shell UID of 2000.")

    def remote(self, command, root=False):
        if root:
            return "su -c " + q(command)
        if self.drop_to_shell:
            return "su --ksu-no-new-privs 2000 -c " + q(command)
        return command

    def shell(self, command, root=False):
        return [*self.cmd, "shell", "-T", self.remote(command, root)]

    def binary_stream(self, command, *, root=False, write=False):
        if os.name == "nt":
            return adb_shell.stream(self.serial, self.remote(command, root), write=write)
        return self.stream(self.shell(command, root), write=write)

    def capture(self, command, root=False):
        return run(self.shell(command, root), strict_stderr=True)

    def script(self, lines):
        return run(self.shell("sh -s"), data=("set -eu\n" + "\n".join(lines) + "\n").encode(),
                   strict_stderr=True)

    @contextmanager
    def stream(self, command, *, write=False, remote=True):
        with tempfile.TemporaryFile() as errors:
            process = subprocess.Popen(command, stdin=subprocess.PIPE if write else subprocess.DEVNULL,
                                       stdout=subprocess.DEVNULL if write else subprocess.PIPE,
                                       stderr=errors, bufsize=BUF)
            try:
                with interruptible(process.kill):
                    yield process.stdin if write else process.stdout
                    if write:
                        process.stdin.close()
                    status = process.wait(timeout=60)
                errors.seek(0)
                message = error_text(errors.read(16384))
                if status or (remote and message):
                    raise Failure(f"ADB stream failed ({status})" + (f": {message}" if message else ""))
            except BaseException:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=10)
                raise
            finally:
                for stream in (process.stdin, process.stdout):
                    if stream and not stream.closed:
                        try:
                            stream.close()
                        except BrokenPipeError:
                            pass

    def list_dirs(self, prefix, root):
        for name in self.child_folders(prefix, root):
            report(name)

    def child_folders(self, prefix, root=False):
        base = ROOT_BASE if root else BASE
        if prefix:
            self.capture(check_dirs(base, [*parents(prefix), prefix]), root)
            base += "/" + prefix
        command = f"cd {q(base)} && find . -mindepth 1 -maxdepth 1 -type d -print0"
        with self.binary_stream(command, root=root) as source:
            value = source.read(8 * BUF + 1)
            if len(value) > 8 * BUF:
                raise Failure("The folder listing exceeds the transfer browser limit.")
        return sorted((prefix + "/" if prefix else "") + relpath(path)
                      for path in value.decode().split("\0") if path)

    def inventory(self, base, selected, root=False):
        # Each find batch emits NUL-terminated names followed by stat lines in the same order.
        batch = """printf '%s\\n' "$#"; printf '%s\\000' "$@"; stat -c '%f|%s|%Y|%y' "$@" """
        command = (f"{check_dirs(base, [*parents(selected), selected])}\ncd {q(base)} || exit 41\n"
                   f"find {q('./' + selected)} -exec sh -c {q(batch)} sh {{}} +")
        entries = {}
        with self.binary_stream(command, root=root) as source:
            for line in iter(lambda: source.readline(32), b""):
                count = int(line)
                if not 0 < count <= MAX_ENTRIES - len(entries):
                    raise Failure("Selection exceeds the inventory entry limit.")
                names = [read_name(source) for _ in range(count)]
                for name in names:
                    if name in entries:
                        raise Failure(f"Duplicate device entry: {name!r}")
                    entries[name] = stat_entry(source.readline(256))
        check_tree(entries, selected)
        return entries

    def tar_backup(self, base, selected, root, target, inventory):
        total = 1024 + sum(512 + (item.size + 511) // 512 * 512 for item in inventory.values())
        command = f"tar -cf - -C {q(base)} {q('./' + selected)}"
        with target.open("xb") as output, self.binary_stream(command, root=root) as source:
            writer = TransferWriter(output, "TAR backup", total)
            for block in iter(lambda: source.read(BUF), b""):
                writer.write(block)
            output.flush()
            os.fsync(output.fileno())
        writer.finish()

    def direct(self, operation, source, target):
        flags = ["-a", "-Z"] if operation == "pull" else ["-Z"]
        command = [*self.cmd, operation, *flags, str(source), str(target)]
        check_cancelled()
        captured = active_job() is not None
        with subprocess.Popen(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE if captured else None,
                              stderr=subprocess.STDOUT if captured else None) as process:
            try:
                with interruptible(process.kill):
                    if captured:
                        for line in process.stdout:
                            report(error_text(line))
                    if process.wait():
                        raise Failure(f"ADB {operation} failed.")
            except BaseException:
                if process.poll() is None:
                    process.kill()
                    process.wait(timeout=10)
                raise

    def hashes(self, base, entries, root=False):
        names = (name for name, item in entries.items() if not item.directory)
        for group in batched(names, 64):
            absolute = [base + "/" + name for name in group]
            if any("\n" in name or "\\" in name for name in absolute):
                command = "\n".join(f"sha256sum < {q(name)} || exit 42" for name in absolute)
            else:
                command = "sha256sum -- " + " ".join(map(q, absolute))
            values = self.capture(command, root).splitlines()
            if len(values) != len(group):
                raise Failure("Unexpected SHA-256 response from device.")
            for name, value in zip(group, values, strict=True):
                if not re.match(rb"^[a-f0-9]{64} ", value) or value[:64].decode() != entries[name].sha256:
                    raise Failure(f"Device SHA-256 mismatch: {name!r}")

    def media_store(self, selected):
        prefix = (BASE + "/" + selected + "/").replace("'", "''")
        condition = f"substr(_data,1,length('{prefix}'))='{prefix}'"
        return self.capture("content query --uri content://media/external_primary/file "
                            "--projection _id:datetaken:date_modified:date_added:_data "
                            f"--where {q(condition)}").decode()

    def destination(self, relative):
        if self.capture("id -u").strip() == b"0":
            raise Failure("Restore requires a non-root ADB shell.")
        if not relative:
            return BASE
        self.capture(check_dirs(BASE, [*reversed(list(parents(relative))), relative]))
        return f"{BASE}/{relative}"

    @contextmanager
    def stage(self, base):
        value = self.capture(f"mktemp -d {q(base + '/.fenrir-XXXXXXXX')}").decode().strip()
        if not re.fullmatch(re.escape(base) + r"/\.fenrir-[a-zA-Z0-9]{8}", value):
            raise Failure("Unexpected staging directory from device.")
        try:
            yield value
        finally:
            try:
                with finish_cleanup():
                    self.capture(f"rm -rf -- {q(value)}")
            except (Failure, OSError, subprocess.TimeoutExpired):
                report("Could not clean Fenrir's staging directory.", error=True)

    def tar_restore(self, source, target, entries):
        self.tar_to_stage(target, entries, lambda archive: copy_selection(source, entries, tar=archive))

    def tar_to_stage(self, target, entries, write):
        total = 10240 + sum(
            1536 + (item.size + 511) // 512 * 512 for item in entries.values()
        )
        command = f"tar -xof - -C {q(target)}"
        with self.binary_stream(command, write=True) as output:
            writer = TransferWriter(output, "TAR restore", total)
            with tarfile.open(fileobj=writer, mode="w|", bufsize=BUF) as archive:
                write(archive)
        writer.finish()

    def direct_restore(self, source, target, entries):
        if self.drop_to_shell:
            raise Failure("A rooted ADB daemon cannot do non-root direct push. Use TAR mode.")
        with tempfile.TemporaryDirectory(prefix="fenrir-push-") as tmp:
            local = Path(tmp)
            copy_selection(source, entries, directory=local)
            for top in local.iterdir():
                self.direct("push", top, target + "/")

    def prepare(self, base, entries, overwrite, resume):
        directories = {name for name, item in entries.items() if item.directory}
        for name in entries:
            directories.update(parents(name))
        # Reject conflicts across the selection before creating directories or publishing any file.
        for group in batched(sorted(directories), 64):
            self.script([
                f"p={q(base + '/' + name)}; "
                'if [ -L "$p" ] || { [ -e "$p" ] && [ ! -d "$p" ]; }; then '
                'printf "Destination folder is blocked: %s\\n" "$p" >&2; exit 43; fi'
                for name in group
            ])
        for group in batched((name for name, item in entries.items() if not item.directory), 64):
            allowed = ' || [ -f "$p" ]' if overwrite or resume else ""
            self.script([f"p={q(base + '/' + name)}; "
                         f'if [ -L "$p" ] || ! {{ [ ! -e "$p" ]{allowed}; }}; then '
                         'printf "Destination file is protected: %s\\n" "$p" >&2; exit 44; fi'
                         for name in group])
        return sorted(directories)

    def stamp(self, base, entries):
        for group in batched(entries.items(), 64):
            times = {}
            for name, item in group:
                times.setdefault(item.mtime, []).append(q(base + "/" + name))
            self.script([f"TZ=UTC0 touch -m -d {q(timestamp_text(stamp))} -- {' '.join(paths)}"
                         for stamp, paths in times.items()])

    def verify_times(self, base, entries):
        reduced = 0
        for group in batched(entries.items(), 64):
            paths = " ".join(q(base + "/" + name) for name, _ in group)
            values = self.capture(f"stat -c '%f|%s|%Y|%y' -- {paths}").splitlines()
            for (name, expected), value in zip(group, values, strict=True):
                actual = stat_entry(value)
                if (actual.directory, actual.size) != (expected.directory, expected.size):
                    raise Failure(f"Restored size or type differs: {name!r}")
                if actual.mtime != expected.mtime:
                    if actual.mtime // NS != expected.mtime // NS:
                        raise Failure(f"Restored modification time differs: {name!r}")
                    reduced += 1
        if reduced:
            print(f"Destination returned reduced timestamp precision for {reduced} entries.", file=sys.stderr)

    def publish(self, stage, base, entries, directories, overwrite, resume):
        created = []
        for group in batched(directories, 64):
            flags = self.script([
                f"p={q(base + '/' + name)}; test ! -L \"$p\"; "
                'if [ -d "$p" ]; then echo old; else mkdir -- "$p"; echo new; fi'
                for name in group
            ]).splitlines()
            created.extend(name for name, flag in zip(group, flags, strict=True) if flag == b"new")
        file_entries = {name: item for name, item in entries.items() if not item.directory}
        for group in batched(file_entries, 64):
            commands = []
            for name in group:
                parent = name.rpartition("/")[0]
                # Shell noclobber reserves a new name without replacing a concurrently created file.
                # The following same-filesystem rename publishes an already verified complete file.
                action = 'mv -fT -- "$src" "$dst"' if overwrite else (
                    'if [ -e "$dst" ]; then cmp -s -- "$src" "$dst" || exit 45; '
                    'else (set -C; : > "$dst") && mv -fT -- "$src" "$dst" || exit 45; fi'
                    if resume else '(set -C; : > "$dst") && mv -fT -- "$src" "$dst" || exit 45'
                )
                commands.append(f"{check_dirs(base, [*parents(parent), parent])}\n"
                                f"src={q(stage + '/' + name)}; dst={q(base + '/' + name)}; "
                                f'test ! -L "$dst"; {action}')
            self.script(commands)
        return {name: entries[name] for name in reversed(created) if name in entries}
