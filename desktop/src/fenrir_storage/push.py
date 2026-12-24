"""Prepare ordinary Windows folders for verified publication on Android."""

import stat
from pathlib import Path

from .archive import MAX_ENTRIES, Entry, Failure, digest, portable, relpath, tar_header
from .jobs import check_cancelled, report
from .transfer import verify_and_publish


def local_inventory(sources):
    roots = [Path(value).absolute() for value in sources]
    if not roots or len({path.name.casefold() for path in roots}) != len(roots):
        raise Failure("Choose folders with distinct names.")
    nodes = {}
    for root in roots:
        if not root.name or not root.is_dir():
            raise Failure(f"Select a folder below a drive root: {root}")
        pending = [(relpath(root.name), root)]
        while pending:
            check_cancelled()
            name, path = pending.pop()
            attrs = path.lstat()
            directory = stat.S_ISDIR(attrs.st_mode)
            if path.is_junction() or not (directory or stat.S_ISREG(attrs.st_mode)):
                raise Failure(f"Links and special files cannot be pushed: {path}")
            if directory:
                for child in path.iterdir():
                    pending.append((f"{name}/{child.name}", child))
                    if len(pending) + len(nodes) >= MAX_ENTRIES:
                        raise Failure("Push selection exceeds the entry limit.")
            checksum = None if directory else digest(path)
            if not directory:
                new = path.lstat()
                if (attrs.st_size, attrs.st_mtime_ns, attrs.st_ino) != (new.st_size, new.st_mtime_ns, new.st_ino):
                    raise Failure(f"Source file changed while being read: {path}")
            nodes[name] = (path, Entry(directory, 0 if directory else attrs.st_size, attrs.st_mtime_ns, checksum))
    portable(nodes)
    return roots, nodes


def write_local_tar(archive, nodes):
    for name, (path, entry) in nodes.items():
        check_cancelled()
        header = tar_header(name, entry)
        if entry.directory:
            archive.addfile(header)
        else:
            with path.open("rb") as payload:
                archive.addfile(header, payload)


def push(args, device):
    base = device.destination(relpath(args.destination) if args.destination not in (None, ".") else None)
    report("Checking the selected Windows folders…")
    roots, nodes = local_inventory(args.source)
    entries = {name: item for name, (_, item) in nodes.items()}
    folders = device.prepare(base, entries, args.overwrite, False)
    report(f"{len(roots):,} folders, {sum(not item.directory for item in entries.values()):,} files "
           f"to {base} via {args.mode.upper()}.")
    if args.dry_run:
        return
    with device.stage(base) as stage:
        if args.mode == "direct":
            for root in roots:
                device.direct("push", root, stage + "/")
        else:
            device.tar_to_stage(stage, entries, lambda archive: write_local_tar(archive, nodes))
        verify_and_publish(device, stage, base, entries, folders, args.overwrite, False, args.verify_restored)
    report(f"Pushed and verified {len(roots):,} folders.")
