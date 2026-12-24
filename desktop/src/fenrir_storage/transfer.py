"""Selective backup sets, resumable transfers, and verified restores."""

import json
import os
import subprocess
import tempfile
from contextlib import contextmanager
from pathlib import Path

from .archive import (
    MAX_ENTRIES, Failure, counts, filename, inspect_archive, load_manifest, manifest, pack_direct, portable,
    relpath, selections, verify_archive, within,
)
from .device import BASE, ROOT_BASE
from .jobs import check_cancelled, report


@contextmanager
def lock(folder):
    with (folder / ".fenrir.lock").open("a+b") as handle:
        handle.seek(0)
        try:
            if os.name == "nt":
                import msvcrt
                msvcrt.locking(handle.fileno(), msvcrt.LK_NBLCK, 1)
            else:
                import fcntl
                fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except OSError as exc:
            raise Failure("Another process is using this backup directory.") from exc
        # Closing the file releases the lock on both platforms.
        yield


def transport(mode, name, direct_paths):
    if mode != "hybrid":
        return mode
    return "direct" if any(within(name, prefix) for prefix in direct_paths) else "tar"


def inventory_match(entries, expected):
    if entries.keys() != expected.keys() or any(
        (entry.directory, entry.size) != (expected[name].directory, expected[name].size)
        for name, entry in entries.items()
    ):
        raise Failure("Archive or transfer does not match the device inventory.")


def backup(args, device):
    folder = Path(args.output)
    folder.mkdir(parents=True, exist_ok=True)
    selected = selections(args.select)
    prefixes = selections(args.direct_select or ["Shifter", "ROM Shifter", "FrostBackup"])
    if args.root and any(transport(args.mode, name, prefixes) == "direct" for name in selected):
        raise Failure("Root-assisted backup requires TAR for those selections.")
    base = ROOT_BASE if args.root else BASE
    with lock(folder):
        prior = [load_manifest(path) for path in folder.glob("ds_*.tar.json")]
        if any(meta["source_serial"] != device.serial for meta in prior):
            raise Failure("Backup set belongs to a different ADB serial. Use a new directory.")
        selections([meta["selected"] for meta in prior] + selected)
        for name in selected:
            check_cancelled()
            backup_selection(args, device, folder, base, name, transport(args.mode, name, prefixes))


def backup_selection(args, device, folder, base, name, mode):
    path = folder / filename(name)
    meta = path.with_suffix(".tar.json")
    pending = path.with_suffix(".tar.json.pending")
    part = path.with_suffix(".tar.part")
    if args.resume and path.is_file() and pending.is_file() and not meta.exists():
        previous = load_manifest(pending)
        if previous["source_serial"] != device.serial:
            raise Failure("Interrupted archive belongs to another ADB serial.")
        verify_archive(path, previous)
        pending.replace(meta)
    if path.exists() or meta.exists():
        if not args.resume or not (path.is_file() and meta.is_file()):
            raise Failure("Archive already exists or is incomplete. Use --resume or a new output directory.")
        previous = load_manifest(meta)
        if previous["source_serial"] != device.serial or previous["root_backup"] != args.root:
            raise Failure("Archive source or root mode differs. Use a new output directory.")
        entries = verify_archive(path, previous, args.verify_source)
        if args.verify_source:
            device.hashes(base, entries, args.root)
        report(f"Reused verified archive {path.name}")
        return
    if args.resume:
        for work in (part, pending):
            work.unlink(missing_ok=True)
    elif part.exists() or pending.exists():
        raise Failure("Interrupted backup found. Retry with --resume.")

    report(f"Backing up {name!r} using {mode.upper()}.")
    inventory = device.inventory(base, name, args.root)
    try:
        if mode == "direct":
            portable(inventory)
            with tempfile.TemporaryDirectory(prefix=".fenrir-pull-", dir=folder) as work:
                payload = Path(work) / "payload"
                device.direct("pull", base + "/" + name, payload)
                pack_direct(payload, part, name, inventory)
        else:
            device.tar_backup(base, name, args.root, part, inventory)
        records = inspect_archive(part, name, args.verify_source)
        inventory_match(records, inventory)
        if args.verify_source:
            device.hashes(base, records, args.root)
        media = None
        if args.media_store:
            try:
                media = {"status": "captured", "rows": device.media_store(name)}
            except (Failure, OSError, subprocess.TimeoutExpired):
                media = {"status": "unavailable"}
                report("MediaStore dates unavailable to the ADB shell.")
        if inventory != device.inventory(base, name, args.root):
            raise Failure("Source changed during backup. Retry after writes to the selection stop.")
        data = manifest(part, name, device.serial, args.root, mode, inventory, media)
        with part.open("r+b") as payload:
            os.fsync(payload.fileno())
        with pending.open("x", encoding="utf-8") as output:
            json.dump(data, output, ensure_ascii=True, separators=(",", ":"))
            output.write("\n")
            output.flush()
            os.fsync(output.fileno())
        if path.exists() or meta.exists():
            raise Failure("An archive appeared during backup.")
        part.replace(path)
        pending.replace(meta)
        report(f"Saved {path.name} ({data['counts']['files']:,} files).")
    finally:
        # Keep a pending manifest if the archive was published before interruption.
        part.unlink(missing_ok=True)
        if not path.exists() or meta.exists():
            pending.unlink(missing_ok=True)


def catalog(folder):
    result = [(load_manifest(meta), meta.with_suffix("")) for meta in sorted(folder.glob("ds_*.tar.json"))]
    if not result:
        raise Failure("No completed backups found.")
    selections([data["selected"] for data, _ in result])
    return result


def selected_archives(folder, request):
    backups = catalog(folder)
    if not request:
        return [(meta, path, [meta["selected"]]) for meta, path in backups]
    requested = selections(request)
    plan = []
    found = set()
    for meta, path in backups:
        names = [name for name in requested if within(name, meta["selected"])]
        if names:
            found.update(names)
            plan.append((meta, path, names))
    if found != set(requested):
        raise Failure(f"Selection is outside the backup set: {sorted(set(requested) - found)!r}")
    return plan


def read_plan(args, hash_files):
    plan = []
    count = 0
    for meta, path, roots in selected_archives(Path(args.output), args.select):
        entries = verify_archive(path, meta, hash_files)
        for root in roots:
            if root not in entries or not entries[root].directory:
                raise Failure(f"Archived directory not found: {root!r}")
            picked = {name: item for name, item in entries.items() if within(name, root)}
            count += len(picked)
            if count > MAX_ENTRIES:
                raise Failure("Restore selection exceeds the entry limit. Restore fewer folders at a time.")
            plan.append((path, root, picked))
    return plan


def show_backup(args):
    if args.action == "catalog":
        for data, path, roots in selected_archives(Path(args.output), args.select):
            report(f"{', '.join(roots)} | {data['counts']['files']:,} files | {path.name}")
    else:
        for _, root, picked in read_plan(args, False):
            report(f"Verified {root!r}: {counts(picked)['files']:,} files.")


def verify_and_publish(device, stage, base, entries, directories, overwrite, resume, verify_restored):
    device.hashes(stage, entries)
    created = device.publish(stage, base, entries, directories, overwrite, resume)
    if verify_restored:
        device.hashes(base, entries)
    files = {name: item for name, item in entries.items() if not item.directory}
    timestamps = files | created
    device.stamp(base, timestamps)
    device.verify_times(base, timestamps)


def restore(args, device):
    prefixes = selections(args.direct_select or ["Shifter", "ROM Shifter", "FrostBackup"])
    base = device.destination(relpath(args.destination) if args.destination else None)
    with lock(Path(args.output)):
        plan = read_plan(args, True)
        for _, root, entries in plan:
            mode = transport(args.mode, root, prefixes)
            if mode == "direct":
                portable(entries)
            report(f"{root!r}: {counts(entries)['files']:,} files via {mode.upper()}.")
        if args.dry_run:
            return
        prepared = [device.prepare(base, entries, args.overwrite, args.resume) for _, _, entries in plan]
        for (path, root, entries), directories in zip(plan, prepared, strict=True):
            check_cancelled()
            mode = transport(args.mode, root, prefixes)
            with device.stage(base) as stage:
                if mode == "tar":
                    device.tar_restore(path, stage, entries)
                else:
                    device.direct_restore(path, stage, entries)
                verify_and_publish(device, stage, base, entries, directories, args.overwrite, args.resume,
                                   args.verify_restored)
            report(f"Restored and verified {root!r}.")
