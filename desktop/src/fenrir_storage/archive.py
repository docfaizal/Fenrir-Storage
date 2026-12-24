"""Read DroidStream backups and write uncompressed Fenrir archives."""

import hashlib
import json
import os
import re
import stat
import tarfile
from dataclasses import dataclass
from decimal import Decimal
from pathlib import Path, PureWindowsPath

from .jobs import check_cancelled

BUF = 1024 * 1024
NS = 1_000_000_000
MAX_ENTRIES = 250_000


class Failure(Exception):
    pass


@dataclass(frozen=True, slots=True)
class Entry:
    directory: bool
    size: int
    mtime: int
    sha256: str | None = None


def relpath(value):
    if not value or value.startswith("/") or "\0" in value or ".." in value.split("/"):
        raise Failure(f"Invalid relative Android path: {value!r}")
    result = "/".join(p for p in value.split("/") if p not in ("", "."))
    if not result:
        raise Failure("Select a folder below shared storage.")
    return result


def within(name, selected):
    return name == selected or name.startswith(selected + "/")


def selections(items):
    paths = list(dict.fromkeys(map(relpath, items)))
    selected = set(paths)
    for path in paths:
        if any(parent in selected for parent in parents(path)):
            raise Failure(f"Overlapping selections: {path!r}")
    return paths


def parents(path):
    while "/" in path:
        path = path.rsplit("/", 1)[0]
        yield path


def filename(path):
    slug = re.sub(r"[^a-zA-Z0-9_-]+", "_", path).strip("_")[:70] or "folder"
    return f"ds_{slug}_{hashlib.sha256(path.encode('utf-8')).hexdigest()[:16]}.tar"


def digest(path):
    with path.open("rb") as source:
        return stream_hash(source)


def stream_hash(source):
    checksum = hashlib.sha256()
    while block := source.read(BUF):
        check_cancelled()
        checksum.update(block)
    return checksum.hexdigest()


def check_tree(entries, selected):
    if selected not in entries or not entries[selected].directory:
        raise Failure(f"Missing selected directory: {selected!r}")
    for name in entries:
        if not within(name, selected):
            raise Failure(f"Unexpected entry outside selection: {name!r}")
        for parent in parents(name):
            if not within(parent, selected):
                break
            if parent not in entries or not entries[parent].directory:
                raise Failure(f"Missing or invalid parent: {parent!r}")


def inspect_archive(path, selected, hash_files=False):
    size = path.stat().st_size
    if size < 1024 or size % 512:
        raise Failure(f"Invalid TAR length: {path.name}")
    entries = {}
    with path.open("rb") as source, tarfile.open(fileobj=source, mode="r:") as archive:
        for member in archive:
            check_cancelled()
            name = relpath(member.name)
            if name in entries or len(entries) >= MAX_ENTRIES:
                raise Failure(f"Duplicate TAR path or entry limit exceeded: {name!r}")
            if not (member.isdir() or member.isreg()) or member.issparse():
                raise Failure(f"Unsupported TAR entry: {name!r}")
            checksum = None
            if member.isreg() and hash_files:
                with archive.extractfile(member) as payload:
                    checksum = stream_hash(payload)
            mtime = int(Decimal(str(member.pax_headers.get("mtime", member.mtime))) * NS)
            entries[name] = Entry(member.isdir(), member.size, mtime, checksum)
        source.seek(archive.offset)
        if source.read(1024) != bytes(1024):
            raise Failure(f"Missing TAR end markers: {path.name}")
        for tail in iter(lambda: source.read(BUF), b""):
            if tail.strip(b"\0"):
                raise Failure(f"Unexpected data after TAR end: {path.name}")
    check_tree(entries, selected)
    return entries


def counts(entries):
    return {
        "files": sum(not item.directory for item in entries.values()),
        "directories": sum(item.directory for item in entries.values()),
        "payload_bytes": sum(item.size for item in entries.values()),
    }


def manifest(path, selected, serial, root, mode, inventory, media):
    return {
        "format": 2,
        "selected": selected,
        "archive": filename(selected),
        "archive_bytes": path.stat().st_size,
        "sha256": digest(path),
        "counts": counts(inventory),
        "source_serial": serial,
        "root_backup": root,
        "mode": mode,
        "mtime_ns": {name: item.mtime for name, item in inventory.items()},
        "media_store": media,
    }


def load_manifest(path):
    with path.open(encoding="utf-8") as source:
        data = json.load(source)
    name = filename(relpath(data["selected"]))
    if (
        data["format"] not in (1, 2)
        or data["archive"] != name
        or path.name not in (name + ".json", name + ".json.pending")
        or not re.fullmatch(r"[a-f0-9]{64}", data["sha256"])
    ):
        raise Failure(f"Invalid manifest: {path.name}")
    return data


def verify_archive(path, data, hash_files=False):
    if not path.is_file() or path.stat().st_size != data["archive_bytes"] or digest(path) != data["sha256"]:
        raise Failure(f"Archive size or SHA-256 mismatch: {path.name}")
    entries = inspect_archive(path, data["selected"], hash_files)
    if counts(entries) != data["counts"]:
        raise Failure(f"Archive inventory mismatch: {path.name}")
    if data["format"] == 2:
        timestamps = data["mtime_ns"]
        if timestamps.keys() != entries.keys() or any(type(n) is not int for n in timestamps.values()):
            raise Failure(f"Invalid timestamp inventory: {path.name}")
        for name, item in entries.items():
            if item.mtime // NS != timestamps[name] // NS:
                raise Failure(f"Archive timestamp mismatch: {name!r}")
            entries[name] = Entry(item.directory, item.size, timestamps[name], item.sha256)
    return entries


def portable(entries):
    """ADB direct transfers must map names losslessly on a Windows host."""
    folded = set()
    for name in entries:
        if name.casefold() in folded or any(
            re.search(r'[<>:"\\|?*\x00-\x1f]', part)
            or part.endswith((".", " "))
            or PureWindowsPath(part).is_reserved()
            for part in name.split("/")
        ):
            raise Failure(f"Name cannot be safely mapped by direct mode: {name!r}; use TAR mode.")
        folded.add(name.casefold())


def host_path(base, name):
    return base.joinpath(*name.split("/"))


def tar_header(name, item):
    header = tarfile.TarInfo(name)
    header.mode = 0o755 if item.directory else 0o644
    header.type = tarfile.DIRTYPE if item.directory else tarfile.REGTYPE
    header.size = item.size
    header.mtime = item.mtime // NS
    header.pax_headers = {"mtime": format(Decimal(item.mtime) / NS, "f")}
    return header


def pack_direct(source, path, selected, inventory):
    expected = set(inventory)
    prefix = selected.rpartition("/")[0]
    actual = {}
    pending = [(source, selected)]
    while pending:
        node, name = pending.pop()
        mode = node.lstat().st_mode
        if name not in expected or not (stat.S_ISDIR(mode) or stat.S_ISREG(mode)):
            raise Failure(f"Unexpected direct transfer entry: {name!r}")
        actual[name] = node
        if stat.S_ISDIR(mode):
            pending.extend((child, f"{name}/{child.name}") for child in node.iterdir())
    if actual.keys() != expected:
        raise Failure(f"Direct pull omitted entries below {prefix or selected!r}")
    with tarfile.open(path, "x:", format=tarfile.PAX_FORMAT) as archive:
        for name, item in inventory.items():
            node = actual[name]
            if item.directory:
                if not node.is_dir():
                    raise Failure(f"Direct pull changed entry type: {name!r}")
                archive.addfile(tar_header(name, item))
            else:
                if not node.is_file() or node.stat().st_size != item.size:
                    raise Failure(f"Direct pull changed entry size or type: {name!r}")
                with node.open("rb") as payload:
                    archive.addfile(tar_header(name, item), payload)


def copy_selection(source, entries, *, tar=None, directory=None):
    """Write a filtered TAR or materialize safe paths for direct ADB push."""
    import shutil

    with tarfile.open(source, "r:") as archive:
        for member in archive:
            check_cancelled()
            name = relpath(member.name)
            if name not in entries:
                continue
            item = entries[name]
            if item.directory:
                if tar is not None:
                    tar.addfile(tar_header(name, item))
                else:
                    host_path(directory, name).mkdir(parents=True, exist_ok=True)
                continue
            with archive.extractfile(member) as payload:
                if tar is not None:
                    tar.addfile(tar_header(name, item), payload)
                else:
                    target = host_path(directory, name)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    with target.open("xb") as output:
                        shutil.copyfileobj(payload, output, BUF)
                    os.utime(target, ns=(item.mtime, item.mtime))
